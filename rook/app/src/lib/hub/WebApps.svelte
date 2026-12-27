<!--
  "Web apps" under Hub: the apps in Rook's list for the connected server. One
  opens in the browser, after the same question as a link. Editing is in Accounts.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import LinkQuestion from "../chat/LinkQuestion.svelte";
  import { reasonOf } from "../chat/protocol";
  import { visible, visibleLine } from "../chat/text";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Icon from "../components/Icon.svelte";
  import Spinner from "../components/Spinner.svelte";
  import { type App, OPEN_SETTINGS } from "./protocol";
  import "./block.css";

  /** Null until read. */
  let apps = $state.raw<App[] | null>(null);
  /** Why the list can't be read. */
  let unread = $state("");
  /** The address the question is about. */
  let asked = $state<string | null>(null);

  async function load() {
    unread = "";
    try {
      apps = await invoke<App[]>("hub_apps");
    } catch (error) {
      apps = null;
      unread = reasonOf(error);
    }
  }

  onMount(() => void load());

  const manage = () => void window.dispatchEvent(new Event(OPEN_SETTINGS));
</script>

<div class="page">
  <h1>Web apps</h1>
  {#if unread}
    <ErrorPanel title="The app list can't be read" reason={visible(unread)}>
      <Button onclick={load}>Try again</Button>
    </ErrorPanel>
  {:else if !apps}
    <Spinner>Reading the app list…</Spinner>
  {:else}
    {#if apps.length === 0}
      <p>No apps to show. Connect a server and add its apps in Accounts.</p>
    {:else}
      <ul class="hub-block" aria-label="Web apps">
        {#each apps as app (app.id)}
          <li>
            <Icon app={app.icon} />
            <div>
              <p>{visible(app.name)}</p>
              {#if app.problem}
                <p class="note"><span aria-hidden="true">{"! "}</span>{visible(app.problem)}</p>
              {:else}
                <p class="note">{app.address === null ? "No address yet." : visibleLine(app.address)}</p>
              {/if}
            </div>
            {#if app.address !== null && !app.problem}
              {const address = $derived(app.address)}
              <Button label="Open {visible(app.name)}" onclick={() => (asked = address)}>Open…</Button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    <Button onclick={manage}>Manage apps in Accounts</Button>
  {/if}
</div>

{#if asked !== null}
  <LinkQuestion address={asked} onanswer={() => (asked = null)} />
{/if}

<style>
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--e);
  }
  ul {
    margin: 0;
    padding: var(--a) var(--d);
    list-style: none;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--c);
    padding-block: var(--c);
  }
  li + li {
    border-top: var(--line);
  }
  li > div {
    flex: 1 1 var(--app-words);
    min-width: 0;
  }
</style>
