<!--
  The field that stands in a chat's place while it is renamed. Enter keeps what
  is typed, Escape leaves the old name, and no name brings the automatic one back.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";

  /** The longest name the backend takes, in characters. */
  const MAX_NAME = 80;

  interface Props {
    /** The chat's title now; empty before it has one. */
    title: string;
    onsave: (name: string) => Promise<void>;
    /** Takes the field away; `back` says the focus is still to go to the chat. */
    onclose: (back: boolean) => void;
  }

  let { title, onsave, onclose }: Props = $props();

  // As it was when the field opened: a title that changes meanwhile isn't typed over.
  const initial = (() => [...visible(title)].slice(0, MAX_NAME).join(""))();
  let input = $state<HTMLInputElement>();
  /** Why the name was not kept. */
  let failed = $state("");
  let isSaving = false;

  onMount(() => {
    input?.focus();
    input?.select();
  });

  async function save() {
    const name = input?.value ?? initial;
    // Untouched, so a chat without a name of its own keeps the automatic one.
    if (name === initial) return onclose(true);
    if (isSaving) return;
    isSaving = true;
    failed = "";
    try {
      await onsave(name);
      onclose(true);
    } catch (error) {
      failed = reasonOf(error);
    } finally {
      isSaving = false;
    }
  }

  function pressed(event: KeyboardEvent) {
    // The list's own keys have no say in the field.
    event.stopPropagation();
    if (event.isComposing || (event.key !== "Enter" && event.key !== "Escape")) return;
    event.preventDefault();
    if (event.repeat) return;
    if (event.key === "Enter") void save();
    else onclose(true);
  }

  /** Going on to another control leaves the old name. */
  function left(event: FocusEvent) {
    if (event.relatedTarget !== null) onclose(false);
  }
</script>

<div class="rename">
  <input
    bind:this={input}
    type="text"
    aria-label="Chat name"
    autocomplete="off"
    spellcheck="false"
    maxlength={MAX_NAME}
    value={initial}
    onkeydown={pressed}
    onblur={left}
  />
  {#if failed}
    <p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>Not renamed: {visible(failed)}</p>
  {/if}
</div>

<style>
  .rename {
    flex: 1;
    min-width: 0;
    padding-left: var(--f);
  }
  input {
    width: 100%;
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  .failed {
    font-size: var(--xs);
    font-weight: var(--strong-weight);
    overflow-wrap: anywhere;
  }
</style>
