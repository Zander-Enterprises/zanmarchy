<!-- The Notifications page: the one switch there is, for the desktop's notices. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import "../hub/block.css";

  /** Null until the backend has said. */
  let isNotifying = $state<boolean | null>(null);
  let failed = $state("");
  const id = $props.id();

  async function read() {
    const on = await invoke<boolean>("notices_on");
    isNotifying = typeof on === "boolean" ? on : null;
  }

  async function notify(event: Event & { currentTarget: HTMLInputElement }) {
    const on = event.currentTarget.checked;
    failed = "";
    try {
      await invoke("notices_set", { on });
    } catch (error) {
      failed = String(error);
    }
    // Also after a failure: the backend says what holds.
    await read().catch((error) => (failed = String(error)));
  }

  onMount(() => void read().catch((error) => (failed = String(error))));
</script>

<div class="page">
  <h1>Notifications</h1>
  <section class="hub-block" aria-labelledby="{id}-title">
    <h2 id="{id}-title">Desktop</h2>
    <label class="switch">
      <input
        type="checkbox"
        checked={isNotifying === true}
        disabled={isNotifying === null}
        aria-describedby="{id}-shows"
        onchange={notify}
      />
      Notifications about answers
    </label>
    <p class="note" id="{id}-shows">
      While Rook's window is not in front, the desktop says that an answer is ready, has failed or waits for your
      permission. It names the project, never the chat. A lock screen may show it too.
    </p>
    {#if failed}
      <p role="alert"><span aria-hidden="true">{"! "}</span>{failed}</p>
    {/if}
  </section>
</div>

<style>
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--e);
  }
  .switch {
    display: flex;
    align-items: center;
    gap: var(--b);
    min-height: var(--hit);
  }
</style>
