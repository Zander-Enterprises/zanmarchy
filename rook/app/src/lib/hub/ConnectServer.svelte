<!--
  "Connect a server" in Settings: how the setting stands, the form that connects
  or changes the connection, and Disconnect. The rules are in docs/rook-hub.md.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, tick } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Spinner from "../components/Spinner.svelte";
  import { atEnter, dropRepeat, hasNoFocus } from "../git/focus";
  import Question from "../git/Question.svelte";
  import { type DisconnectQuestion, REFUSED_ADDRESS, REFUSED_TOKEN, type Status } from "./protocol";

  const id = $props.id();
  let status = $state.raw<Status | null>(null);
  /** Why the status can't be read. */
  let unread = $state("");
  /** Whether the form is open over a connection. */
  let isChanging = $state(false);
  let address = $state("");
  let token = $state("");
  /** Why the newest connect or disconnect failed. */
  let failed = $state("");
  /** What runs now; nothing else is started meanwhile. */
  let running = $state<"" | "connect" | "ask" | "disconnect">("");
  let question = $state.raw<DisconnectQuestion | null>(null);

  let section = $state<HTMLElement>();
  let heading = $state<HTMLElement>();
  let stateLine = $state<HTMLElement>();
  let addressField = $state<HTMLInputElement>();
  let tokenField = $state<HTMLInputElement>();
  let changeButton = $state<HTMLElement>();
  let disconnectButton = $state<HTMLElement>();

  const hasForm = $derived(!status?.connected || isChanging);
  /** Also with a problem, on or off: a token may be saved where Rook can't read it. */
  const mayHaveToken = $derived(Boolean(status?.token_set || status?.problem));
  /** The address on screen: the one being typed, or else the connected one. */
  const onScreen = $derived(hasForm ? address : (status?.address ?? ""));
  const isUnencrypted = $derived(onScreen.trim().toLowerCase().startsWith("http://"));
  /** The field that the failure is about, where that is clear. */
  const blamed = $derived.by(() => {
    if (failed.startsWith(REFUSED_ADDRESS)) return "address";
    return failed.startsWith(REFUSED_TOKEN) ? "token" : null;
  });

  onMount(() => void look());

  async function look() {
    try {
      status = await invoke<Status>("hub_status");
      unread = "";
    } catch (error) {
      unread = reasonOf(error);
    }
  }

  /** What had the focus can be gone: it then goes to the line that says how things stand. */
  async function keepFocus() {
    await tick();
    if (hasNoFocus()) (stateLine ?? heading)?.focus();
  }

  async function retry() {
    await look();
    await keepFocus();
  }

  async function connect() {
    if (running) return;
    running = "connect";
    failed = "";
    try {
      await invoke("hub_connect", { address, token });
    } catch (error) {
      return refused(error);
    }
    token = "";
    await look();
    address = "";
    isChanging = false;
    running = "";
    await keepFocus();
  }

  /** The form stays, with what was typed, however the setting stands now. */
  async function refused(error: unknown) {
    failed = reasonOf(error);
    isChanging = true;
    // A connect that fails can still have changed something.
    await look();
    running = "";
    await keepFocus();
    // Never away from somewhere the owner has gone meanwhile.
    if (!section?.contains(document.activeElement)) return;
    if (blamed === "address") addressField?.focus();
    if (blamed === "token") tokenField?.focus();
  }

  async function change() {
    if (running) return;
    address = status?.address ?? "";
    failed = "";
    isChanging = true;
    await tick();
    addressField?.focus();
  }

  async function cancel() {
    if (running) return;
    address = "";
    failed = "";
    isChanging = false;
    await tick();
    changeButton?.querySelector("button")?.focus();
  }

  async function askDisconnect() {
    if (running) return;
    running = "ask";
    failed = "";
    try {
      question = await invoke<DisconnectQuestion>("hub_ask_disconnect");
    } catch (error) {
      failed = reasonOf(error);
    }
    running = "";
  }

  async function answer(isConfirmed: boolean) {
    const confirmation = question?.token;
    question = null;
    // The question has closed: back to what asked it.
    disconnectButton?.querySelector("button")?.focus();
    if (!isConfirmed) return;
    running = "disconnect";
    try {
      await invoke("hub_disconnect", { confirmation });
      address = "";
      token = "";
    } catch (error) {
      // It can be off all the same, with something left to delete by hand.
      failed = reasonOf(error);
    }
    await look();
    running = "";
    await keepFocus();
  }

  /** The token stays in the page only as long as its field. */
  function forgetsToken(field: HTMLInputElement) {
    return () => {
      token = "";
      field.value = "";
    };
  }

  /** The IDs that apply, as `aria-describedby` wants them. */
  const idsOf = (...ids: (string | false | null | undefined)[]) => ids.filter(Boolean).join(" ") || undefined;
</script>

{#snippet disconnect()}
  <div bind:this={disconnectButton}>
    <Button form="danger" unavailable={running !== ""} onclick={askDisconnect}>Disconnect…</Button>
  </div>
{/snippet}

{#snippet note()}
  {#if isUnencrypted}<p class="note" id="{id}-http">With http://, the connection isn't encrypted.</p>{/if}
{/snippet}

<!-- The rest of a double click and Enter held down do nothing on a button. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
  aria-labelledby="{id}-title"
  bind:this={section}
  onkeydowncapture={dropRepeat}
  onclickcapture={dropRepeat}
>
  <h2 id="{id}-title" tabindex="-1" bind:this={heading}>Connect a server</h2>

  {#if unread}
    <ErrorPanel title="The setting can't be read" reason={unread}>
      <Button onclick={retry}>Try again</Button>
    </ErrorPanel>
  {:else if !status}
    <Spinner>Reading the setting…</Spinner>
  {:else}
    <p tabindex="-1" bind:this={stateLine} aria-describedby={idsOf(!hasForm && isUnencrypted && `${id}-http`)}>
      {#if !status.connected}
        No server is connected. Connecting saves your server's address, and its API token if you enter one, on this PC.
        Rook can't show your server's apps yet.
      {:else if status.address}
        Connected to {status.address}. {status.token_set ? "An API token is saved." : "No API token is saved."}
      {:else}
        A server is connected, but Rook can't use what is saved for it.
      {/if}
    </p>
    <!-- A connect can fail for the very reason that is shown here; once is enough. -->
    {#if status.problem && status.problem !== failed}
      <p role="alert"><span aria-hidden="true">{"! "}</span>{status.problem}</p>
    {/if}

    {#if hasForm}
      <label for="{id}-address">Server address</label>
      <input
        id="{id}-address"
        type="text"
        inputmode="url"
        autocomplete="off"
        spellcheck="false"
        readonly={running !== ""}
        aria-invalid={blamed === "address" || undefined}
        aria-describedby={idsOf(isUnencrypted && `${id}-http`, blamed === "address" && `${id}-failed`)}
        bind:this={addressField}
        bind:value={address}
        onkeydown={(event) => atEnter(event, connect)}
      />
      {@render note()}
      <label for="{id}-token">API token (optional)</label>
      <input
        id="{id}-token"
        type="password"
        autocomplete="off"
        readonly={running !== ""}
        aria-invalid={blamed === "token" || undefined}
        aria-describedby={idsOf(mayHaveToken && `${id}-removes`, blamed === "token" && `${id}-failed`)}
        bind:this={tokenField}
        bind:value={token}
        onkeydown={(event) => atEnter(event, connect)}
        {@attach forgetsToken}
      />
      {#if mayHaveToken}
        <p class="note" id="{id}-removes">
          Leaving this empty removes {status.token_set ? "the saved token" : "any saved token"}.
        </p>
      {/if}
      <div class="row">
        <Button form="primary" unavailable={running !== ""} onclick={connect}>
          {status.connected ? "Save" : "Connect"}
        </Button>
        {#if status.connected}
          <Button unavailable={running !== ""} onclick={cancel}>Cancel</Button>
        {:else if status.problem}
          <!-- A switch that is a link can only be cleared this way. -->
          {@render disconnect()}
        {/if}
      </div>
    {:else}
      {@render note()}
      <div class="row">
        <div bind:this={changeButton}>
          <Button unavailable={running !== ""} onclick={change}>Change connection…</Button>
        </div>
        {@render disconnect()}
      </div>
    {/if}

    {#if running === "connect"}
      <Spinner>Connecting…</Spinner>
    {:else if running === "disconnect"}
      <Spinner>Disconnecting…</Spinner>
    {/if}
  {/if}

  {#if failed}
    <p role="alert" id="{id}-failed"><span aria-hidden="true">{"! "}</span>{failed}</p>
  {/if}

  {#if question}
    <Question title="Disconnect from the server?" yes="Disconnect" form="danger" onanswer={answer}>
      <p>{question.description}</p>
    </Question>
  {/if}
</section>

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--c);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
    overflow-wrap: anywhere;
  }
  label {
    font-size: var(--sm);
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
  input[readonly] {
    border-style: dotted;
    color: var(--secondary);
  }
  .note {
    color: var(--secondary);
    font-size: var(--sm);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
