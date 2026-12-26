<!-- The settings of the app itself, in one block of the Settings page. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import Button from "../components/Button.svelte";
  import "../hub/block.css";
  import { changeSize, readSize, textSize } from "./textSize.svelte";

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

  onMount(() => {
    void read().catch((error) => (failed = String(error)));
    void readSize();
  });
</script>

<section class="hub-block" aria-labelledby="{id}-title" data-app-settings>
  <h2 id="{id}-title">This app</h2>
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

  <p role="status">Size of everything: {textSize.percent === null ? "…" : `${textSize.percent} %`}</p>
  <div class="row" role="group" aria-label="Size of everything">
    <Button onclick={() => void changeSize("smaller")}>Smaller</Button>
    <Button onclick={() => void changeSize("larger")}>Larger</Button>
    <Button onclick={() => void changeSize("normal")}>Normal size</Button>
  </div>
  <p class="note">Also with Ctrl and minus, plus or 0. From 80 to 200 %.</p>
  {#if textSize.failed}
    <p role="alert"><span aria-hidden="true">{"! "}</span>{textSize.failed}</p>
  {/if}
</section>

<style>
  .switch {
    display: flex;
    align-items: center;
    gap: var(--b);
    min-height: var(--hit);
  }
</style>
