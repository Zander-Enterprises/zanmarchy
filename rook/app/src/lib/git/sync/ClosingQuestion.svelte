<!--
  Asks before Rook closes during a push. The backend holds the window open and
  sends the event; only a yes here closes it. The question stays when the push ends.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { reasonOf } from "../../chat/protocol";
  import { visible } from "../../chat/text";
  import Question from "../Question.svelte";
  import { CLOSING_EVENT, SYNC_EVENT, type SyncEvent } from "./protocol";

  let isAsking = $state(false);
  /** Another push may have started, so the backend is asked each time. */
  let isPushing = $state(true);
  let failed = $state("");

  onMount(() => {
    const listening = [
      listen(CLOSING_EVENT, () => {
        isAsking = true;
        void look();
      }),
      listen<SyncEvent>(SYNC_EVENT, ({ payload }) => {
        if (isAsking && payload.doing === null) void look();
      }),
    ];
    // Without events nothing can ask here; App says so when the backend is gone.
    for (const one of listening) one.catch(() => {});
    const stop = (unlisten: UnlistenFn) => unlisten();
    return () => listening.forEach((one) => void one.then(stop, () => {}));
  });

  async function look() {
    try {
      isPushing = await invoke<boolean>("git_is_pushing");
    } catch {
      // The careful words are right for both.
      isPushing = true;
    }
  }

  async function close(): Promise<boolean> {
    failed = "";
    try {
      await invoke("git_close_rook");
      return true;
    } catch (error) {
      failed = reasonOf(error);
      return false;
    }
  }
</script>

{#if isAsking}
  <Question
    title={isPushing ? "Close Rook during a push?" : "The push has ended. Close Rook?"}
    no="Keep Rook open"
    yes={isPushing ? "Stop the push and close" : "Close Rook"}
    form={isPushing ? "danger" : "secondary"}
    prepare={close}
    waiting="Closing…"
    onanswer={() => (isAsking = false)}
  >
    <p role="status">
      {#if isPushing}
        Rook is sending commits to a server. If you keep Rook open, the push goes on. If you stop it, the server may
        already have the commits: fetch after the next start to see.
      {:else}
        The push ended while you were asked, so closing stops nothing. Keep Rook open to see what came of it.
      {/if}
    </p>
    {#snippet problem()}
      {#if failed}<p role="alert"><span aria-hidden="true">{"! "}</span>Rook did not close: {visible(failed)}</p>{/if}
    {/snippet}
  </Question>
{/if}
