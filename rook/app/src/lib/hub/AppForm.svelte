<!--
  The form that adds an app to the hub, or changes one's name and address.
  Make a new one for each app. The rules for both are in the backend.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, tick, untrack } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import { idsOf } from "../components/aria";
  import Button from "../components/Button.svelte";
  import Icon from "../components/Icon.svelte";
  import { appIcons } from "../components/icons";
  import Spinner from "../components/Spinner.svelte";
  import { atEnter, hasNoFocus, isForInputMethod } from "../git/focus";
  import { type App, type Icon as AppIcon, REFUSED_APP_ADDRESS, REFUSED_NAME } from "./protocol";

  interface Props {
    /** The app to change, or null to add one. */
    app: App | null;
    /** The list has changed: show it again and close this. */
    onsaved: (name: string) => void;
    oncancel: () => void;
    /** What a screen reader is to say now. */
    onnews: (words: string) => void;
  }

  let { app, onsaved, oncancel, onnews }: Props = $props();

  const id = $props.id();
  /** The address as saved, to tell whether it was changed. */
  const saved = untrack(() => app?.address ?? "");
  let name = $state(untrack(() => app?.name ?? ""));
  let address = $state(saved);
  let icon = $state<AppIcon>("notes");
  /** Why the newest save failed. */
  let failed = $state("");
  let isSaving = $state(false);

  let form = $state<HTMLElement>();
  let nameField = $state<HTMLInputElement>();
  let addressField = $state<HTMLInputElement>();

  const choices = Object.keys(appIcons) as AppIcon[];
  const isHidden = $derived(Boolean(app?.has_address) && app?.address === null);
  /** The field that the failure is about, where that is clear. */
  const blamed = $derived.by(() => {
    if (failed.startsWith(REFUSED_APP_ADDRESS)) return "address";
    return failed.startsWith(REFUSED_NAME) ? "name" : null;
  });

  onMount(() => nameField?.focus());

  const titled = (word: string) => word.charAt(0).toUpperCase() + word.slice(1);

  async function save() {
    if (isSaving) return;
    isSaving = true;
    failed = "";
    onnews("Saving…");
    try {
      if (app) {
        // An unchanged address isn't sent, so an old one can't refuse a new name.
        // The backend drops spaces around it, so they are no change.
        const isUnchanged = address.trim() === saved.trim();
        await invoke("hub_app_edit", { id: app.id, name, address: isUnchanged ? null : address });
      } else {
        await invoke("hub_app_add", { name, icon, address });
      }
    } catch (error) {
      return refused(error);
    }
    onsaved(name);
  }

  /** The form stays, with what was typed. */
  async function refused(error: unknown) {
    failed = reasonOf(error);
    isSaving = false;
    // The refusal is an alert, which says itself.
    onnews("");
    await tick();
    // The form can have gone meanwhile, and with it what is read below.
    if (!form?.isConnected) return;
    const field = blamed === "address" ? addressField : nameField;
    // Never away from somewhere the owner has gone meanwhile.
    if (hasNoFocus() || (blamed && form?.contains(document.activeElement))) field?.focus();
  }

  function cancel() {
    if (!isSaving) oncancel();
  }

  /** Escape is Cancel. */
  function pressed(event: KeyboardEvent) {
    // While an input method's word is open, Escape drops that word.
    if (event.key !== "Escape" || isForInputMethod(event)) return;
    event.preventDefault();
    cancel();
  }
</script>

{#snippet refusal()}
  <p role="alert" id="{id}-failed"><span aria-hidden="true">{"! "}</span>{failed}</p>
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="fields" role="group" aria-labelledby="{id}-title" bind:this={form} onkeydown={pressed}>
  <h3 id="{id}-title">{app ? `Edit ${app.name}` : "Add an app"}</h3>

  <label for="{id}-name">Name</label>
  <input
    id="{id}-name"
    type="text"
    autocomplete="off"
    readonly={isSaving}
    aria-invalid={blamed === "name" || undefined}
    aria-describedby={idsOf(blamed === "name" && `${id}-failed`)}
    bind:this={nameField}
    bind:value={name}
    onkeydown={(event) => atEnter(event, save)}
  />
  {#if blamed === "name"}{@render refusal()}{/if}

  <label for="{id}-address">Address</label>
  <input
    id="{id}-address"
    type="text"
    inputmode="url"
    autocomplete="off"
    spellcheck="false"
    readonly={isSaving}
    aria-invalid={blamed === "address" || undefined}
    aria-describedby={idsOf(app?.problem && `${id}-problem`, `${id}-hint`, blamed === "address" && `${id}-failed`)}
    bind:this={addressField}
    bind:value={address}
    onkeydown={(event) => atEnter(event, save)}
  />
  {#if blamed === "address"}{@render refusal()}{/if}
  {#if app?.problem}
    <p class="note" id="{id}-problem">The saved address can't be used on this server.</p>
  {/if}
  <p class="note" id="{id}-hint">
    A path on your server, such as /jellyfin/, or a full address there.
    {#if isHidden}
      An address is saved but not shown, as it may hold a name or password. Leave this empty to keep it, or type a new one
      to replace it.
    {:else if saved}
      Leaving this empty removes the address.
    {:else}
      It can be set later.
    {/if}
  </p>

  {#if !app}
    <fieldset>
      <legend>Icon</legend>
      {#each choices as choice (choice)}
        <label class="choice">
          <input
            type="radio"
            name="{id}-icon"
            value={choice}
            bind:group={icon}
            onkeydown={(event) => atEnter(event, save)}
          />
          <Icon app={choice} />
          {titled(choice)}
        </label>
      {/each}
    </fieldset>
  {/if}

  <div class="row">
    <Button form="primary" unavailable={isSaving} onclick={save}>{app ? "Save" : "Add app"}</Button>
    <Button unavailable={isSaving} onclick={cancel}>Cancel</Button>
  </div>
  {#if isSaving}<Spinner silent>Saving…</Spinner>{/if}
  {#if failed && !blamed}{@render refusal()}{/if}
</div>

<style>
  .fields {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--c);
    /* The whole row, where it stands in place of one. */
    flex: 1 1 100%;
  }
  h3 {
    margin: 0;
    font-size: var(--base);
  }
  fieldset {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
    min-width: 0;
    margin: 0;
    padding: 0;
    border: none;
  }
  legend {
    padding: 0;
    margin-bottom: var(--a);
    font-size: var(--sm);
  }
  .choice {
    display: flex;
    align-items: center;
    gap: var(--a);
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border-radius: var(--r);
    background: var(--hover);
    cursor: pointer;
  }
</style>
