<!-- Which model answers, beside the composer: chosen for every chat, or pinned to this one (#60). -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { tick, untrack } from "svelte";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Spinner from "../components/Spinner.svelte";
  import type { Conversation } from "./conversation.svelte";
  import { type ModelEntry, reasonOf } from "./protocol";
  import { visible } from "./text";

  interface Props {
    conversation: Conversation;
  }

  let { conversation }: Props = $props();

  let host = $state<HTMLElement>();
  let menu = $state<HTMLElement>();
  let isOpen = $state(false);
  /** Where the list is: fixed, as the composer's scroll box would cut it off. It ends where the
      button ends, which stands at the end of the row. */
  let position = $state("");
  /** The runtime's list, best first; null until it has been read. */
  let models = $state<ModelEntry[] | null>(null);
  /** Why it could not be read. */
  let problem = $state("");

  const pinned = $derived(conversation.pinnedModel);
  /** The pin or the choice. With neither, Rook takes the first of the list. */
  const saved = $derived(pinned ?? conversation.chosenModel);
  const current = $derived(saved ?? models?.[0]?.name ?? null);
  const isMissing = $derived(models !== null && current !== null && !models.some((entry) => entry.name === current));
  const isBlocked = $derived(
    conversation.session === null ||
      conversation.running !== undefined ||
      conversation.asking ||
      conversation.switching !== "",
  );

  // Another chat may have another pin, and models come and go.
  $effect(() => {
    void conversation.session;
    untrack(() => void load());
  });

  async function load(): Promise<void> {
    try {
      models = await invoke<ModelEntry[]>("model_list");
      problem = "";
    } catch (error) {
      models = null;
      problem = reasonOf(error);
    }
  }

  /** The model in use, or else the list itself, so that the keys work at once. */
  function focusList(): void {
    const first = menu?.querySelector<HTMLElement>('[aria-current="true"]') ?? menu?.querySelector("li button");
    (first ?? menu)?.focus();
  }

  async function open(): Promise<void> {
    const at = host?.getBoundingClientRect();
    // From the right: the button stands at the end of the composer.
    position = at ? `right: ${window.innerWidth - at.right}px; bottom: ${window.innerHeight - at.top}px` : "";
    isOpen = true;
    await tick();
    focusList();
    await load();
    await tick();
    if (document.activeElement === menu) focusList();
  }

  async function close(): Promise<void> {
    isOpen = false;
    await tick();
    host?.querySelector("button")?.focus();
  }

  /** In a pinned chat only this chat changes; otherwise every chat does. */
  function choose(name: string): void {
    if (isBlocked) return;
    void (pinned === null ? conversation.chooseModel(name) : conversation.pinModel(name));
    void close();
  }

  function togglePin(): void {
    void conversation.pinModel(pinned === null ? current : null);
    void close();
  }

  function keys(event: KeyboardEvent): void {
    if (!isOpen) return;
    if (event.key === "Escape") {
      // Used here, so that nothing around it acts on it too.
      event.preventDefault();
      void close();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const options = [...(menu?.querySelectorAll<HTMLElement>("li button") ?? [])];
    if (options.length === 0) return;
    event.preventDefault();
    const at = options.indexOf(document.activeElement as HTMLElement);
    const step = event.key === "ArrowDown" ? 1 : -1;
    const from = at < 0 && step < 0 ? 0 : at;
    options[(from + step + options.length) % options.length]?.focus();
  }

  /** A press or the focus anywhere else closes the list. */
  function elsewhere(target: EventTarget | null): void {
    if (isOpen && target instanceof Node && !host?.contains(target)) isOpen = false;
  }
</script>

<svelte:window onpointerdown={(event) => elsewhere(event.target)} onresize={() => (isOpen = false)} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="model" bind:this={host} onkeydown={keys} onfocusout={(event) => elsewhere(event.relatedTarget)}>
  <Button round expanded={isOpen} onclick={() => void (isOpen ? close() : open())}>
    {#if conversation.switching}
      <Spinner>{conversation.switching}</Spinner>
    {:else if current !== null}
      <!-- Read out, not shown: the chip stands where the model is chosen. -->
      <span class="sr-only">Model:</span>{" "}{visible(current)}{pinned !== null ? " · Pinned" : saved === null ? " · Automatic" : ""}{isMissing
        ? " · Missing"
        : ""}
    {:else if problem}
      Models could not be read
    {:else if models === null}
      Loading models…
    {:else}
      No model installed
    {/if}
  </Button>

  {#if isOpen}
    <div class="menu" style={position} bind:this={menu} tabindex="-1" role="group" aria-label="Choose a model">
      {#if conversation.running}
        <p>You can change the model when the answer has ended.</p>
      {/if}
      {#if isMissing && current !== null}
        <p>{visible(current)} can't be used on this PC now. Choose another model.</p>
      {/if}
      {#if problem}
        <ErrorPanel title="The models could not be read" reason={visible(problem)}>
          <Button onclick={() => void load()}>Try again</Button>
        </ErrorPanel>
      {:else if models === null}
        <Spinner>Loading models…</Spinner>
      {:else if models.length === 0}
        <p>No model installed. Get one in a terminal with <code>ollama pull &lt;model&gt;</code>, then open this list again.</p>
      {:else}
        <ul aria-label="Models">
          {#each models as entry (entry.name)}
            <li>
              <button
                type="button"
                aria-current={entry.name === current ? "true" : undefined}
                aria-disabled={isBlocked || undefined}
                onclick={() => choose(entry.name)}
              >
                <span>{visible(entry.name)}</span>
                <span class="place">Runs on this PC</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
      <label>
        <input
          type="checkbox"
          checked={pinned !== null}
          disabled={isBlocked || (pinned === null && (current === null || isMissing))}
          onchange={togglePin}
        />
        Pin for this chat
      </label>
      {#if pinned !== null}
        <p class="place">A model chosen here changes only this chat.</p>
      {/if}
    </div>
  {/if}
</div>

<style>
  .model {
    min-width: 0;
  }
  .menu {
    position: fixed;
    z-index: var(--popover);
    display: grid;
    gap: var(--b);
    width: var(--model-picker);
    max-height: var(--model-picker-limit);
    overflow: auto;
    margin-bottom: var(--b);
    padding: var(--b);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
    box-shadow: var(--shadow);
    font-size: var(--sm);
  }
  p {
    padding-inline: var(--b);
  }
  ul {
    display: grid;
    gap: var(--a);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li button {
    display: grid;
    gap: var(--a);
    width: 100%;
    min-height: var(--hit);
    padding: var(--a) var(--b);
    /* Shown only on a model that can't be chosen now. */
    border: var(--outline);
    border-color: transparent;
    border-radius: var(--r);
    overflow-wrap: anywhere;
    text-align: start;
    cursor: pointer;
  }
  li button:hover {
    background: var(--hover);
  }
  li button[aria-current] {
    background: var(--hover);
    box-shadow: var(--chosen);
  }
  li button[aria-disabled] {
    border-color: var(--control);
    border-style: dotted;
    color: var(--secondary);
    cursor: not-allowed;
  }
  .place {
    color: var(--secondary);
    font-size: var(--xs);
  }
  label {
    display: flex;
    align-items: center;
    gap: var(--b);
    min-height: var(--hit);
    padding-inline: var(--b);
  }
</style>
