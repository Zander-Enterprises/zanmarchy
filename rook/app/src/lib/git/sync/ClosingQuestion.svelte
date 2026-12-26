<!--
  Asks before Rook closes during a push, a merge or the opening of a pull
  request, or with unsaved editor text. The backend holds the window open and
  sends the event; only a yes here closes it. The question stays when what it is
  about has ended.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { reasonOf } from "../../chat/protocol";
  import { visible } from "../../chat/text";
  import { unsavedCount } from "../../editor/files.svelte";
  import { PULLS_EVENT, type Sending } from "../pulls/protocol";
  import Question from "../Question.svelte";
  import { CLOSING_EVENT, SYNC_EVENT, type SyncEvent } from "./protocol";

  type About = "push" | Sending;

  const TITLES: Record<About, string> = {
    push: "Close Rook during a push?",
    merge: "Close Rook during a merge?",
    opening: "Close Rook while a pull request is being opened?",
  };
  const WITH_UNSAVED: Record<About, string> = {
    push: "Close Rook during a push with unsaved text?",
    merge: "Close Rook during a merge with unsaved text?",
    opening: "Close Rook while a pull request is being opened with unsaved text?",
  };
  const ENDED: Record<About, string> = { push: "push", merge: "merge", opening: "opening of the pull request" };

  let isAsking = $state(false);
  /** Another push may have started, so the backend is asked each time. */
  let isPushing = $state(false);
  let writing = $state<Sending | null>(null);
  /** What the question was last about; null if that had ended before it could be asked. */
  let was = $state<About | null>(null);
  /** Whether unsaved text was a reason since the question opened. */
  let wasUnsaved = $state(false);
  let failed = $state("");

  const now = $derived(isPushing ? "push" : writing);
  const unsaved = $derived(unsavedCount());
  const hasReason = $derived(now !== null || unsaved > 0);
  const title = $derived.by(() => {
    if (now && unsaved > 0) return WITH_UNSAVED[now];
    if (now) return TITLES[now];
    if (unsaved > 0) return "Close Rook with unsaved text?";
    if (was && wasUnsaved) return `The ${ENDED[was]} has ended and nothing is unsaved any more. Close Rook?`;
    if (was) return `The ${ENDED[was]} has ended. Close Rook?`;
    if (wasUnsaved) return "Nothing is unsaved any more. Close Rook?";
    return "What Rook was doing has ended. Close Rook?";
  });
  const endedBody = $derived.by(() => {
    if (was && wasUnsaved) {
      return `The ${ENDED[was]} ended and the unsaved text was saved or let go while you were asked, so closing stops nothing and loses nothing. Keep Rook open to see what came of it.`;
    }
    if (was) {
      return `The ${ENDED[was]} ended while you were asked, so closing stops nothing. Keep Rook open to see what came of it.`;
    }
    if (wasUnsaved) {
      return "The unsaved text was saved or let go while you were asked, so closing loses nothing. Keep Rook open to see your files.";
    }
    return "What Rook was doing ended while you were asked, so closing stops nothing. Keep Rook open to see what came of it.";
  });

  // Tell the backend the number whenever it changes, and once at the start.
  $effect(() => {
    const count = unsaved;
    void invoke("editor_unsaved", { count }).catch(() => {});
  });

  $effect(() => {
    if (isAsking && unsaved > 0) wasUnsaved = true;
  });

  onMount(() => {
    const again = () => {
      if (isAsking) void look();
    };
    const listening = [
      // Looked at first, so that the question never names the wrong thing.
      listen(CLOSING_EVENT, () => void look().then(() => (isAsking = true))),
      listen<SyncEvent>(SYNC_EVENT, ({ payload }) => {
        if (payload.doing === null) again();
      }),
      listen(PULLS_EVENT, again),
    ];
    // Without events nothing can ask here; App says so when the backend is gone.
    for (const one of listening) one.catch(() => {});
    const stop = (unlisten: UnlistenFn) => unlisten();
    return () => listening.forEach((one) => void one.then(stop, () => {}));
  });

  async function look() {
    if (unsaved > 0) wasUnsaved = true;
    try {
      [isPushing, writing] = await Promise.all([
        invoke<boolean>("git_is_pushing"),
        invoke<Sending | null>("git_pull_sending"),
      ]);
    } catch {
      // The careful words are right for both.
      isPushing = true;
    }
    was = isPushing ? "push" : (writing ?? was);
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
    {title}
    no="Keep Rook open"
    yes={unsaved > 0
      ? "Close and lose the changes"
      : isPushing
        ? "Stop the push and close"
        : writing
          ? "Close Rook anyway"
          : "Close Rook"}
    form={hasReason ? "danger" : "secondary"}
    prepare={close}
    waiting="Closing…"
    onanswer={() => {
      isAsking = false;
      // The next question is about what runs then.
      was = null;
      wasUnsaved = false;
    }}
  >
    <div role="status">
      {#if isPushing}
        <p>
          Rook is sending commits to a server. If you keep Rook open, the push goes on. If you stop it, the server may
          already have the commits: fetch after the next start to see.
        </p>
      {/if}
      {#if writing}
        <p>
          Rook is waiting for a server to {writing === "merge" ? "merge" : "open"} a pull request. Closing does not call
          it back: the server may still do it, and Rook can't show what came of it. Look at the pull requests after the
          next start to see.
        </p>
      {/if}
      {#if unsaved > 0}
        <p>
          {unsaved === 1 ? "1 file has" : `${unsaved} files have`} text that isn't saved. Closing loses it.
        </p>
      {/if}
      {#if !hasReason}
        <p>{endedBody}</p>
      {/if}
    </div>
    {#snippet problem()}
      {#if failed}<p role="alert"><span aria-hidden="true">{"! "}</span>Rook did not close: {visible(failed)}</p>{/if}
    {/snippet}
  </Question>
{/if}
