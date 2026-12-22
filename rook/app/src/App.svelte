<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { addToDraft, receiveAsks } from "./ask";
  import ChatView from "./lib/chat/ChatView.svelte";
  import { Conversation } from "./lib/chat/conversation.svelte";
  import SendControls from "./lib/chat/SendControls.svelte";
  import SendNotice from "./lib/chat/SendNotice.svelte";
  import { withoutSent } from "./lib/chat/text";
  import { ASKED, hintFor } from "./lib/chat/words";
  import type { Location } from "./lib/shell/location";
  import Shell from "./lib/shell/Shell.svelte";

  const version = invoke<string>("app_version");
  const conversation = new Conversation();
  let draft = $state("");
  let location = $state<Location>({ kind: "session" });
  let shell = $state<ReturnType<typeof Shell>>();

  const toTextBox = () => shell?.focusComposer();

  /**
   * Text from `rook --ask` came into the box, and the owner has not pressed Send
   * or emptied the box since. Any program can put text there, also right before
   * an Enter, so until then Enter doesn't send.
   */
  let hasAsked = $state(false);
  let askedAt = 0;
  /** How long Send does nothing after such text, in milliseconds: a press that was already on its way would send it unread. */
  const PAUSE = 1000;

  onMount(() =>
    receiveAsks((texts) => {
      draft = addToDraft(draft, texts);
      hasAsked = true;
      askedAt = performance.now();
      conversation.news = ASKED;
    }),
  );
  $effect(() => {
    if (draft === "") hasAsked = false;
  });

  onMount(() => {
    void conversation.open();
    return () => conversation.close();
  });

  function pressEnter() {
    if (!hasAsked) void send();
  }

  /** Only the owner's Enter or Send comes here. The box keeps what isn't sent. */
  async function send() {
    const text = draft;
    if (text.trim() === "" || !conversation.isReady) return;
    if (hasAsked && performance.now() - askedAt < PAUSE) return;
    hasAsked = false;
    location = { kind: "session" };
    if (await conversation.send(text)) draft = withoutSent(draft, text);
  }
</script>

<Shell
  bind:this={shell}
  bind:draft
  bind:location
  folder={conversation.folder}
  sessionTitle={conversation.messages.length > 0 ? "Conversation" : "New session"}
  composerHint={hintFor(conversation, hasAsked)}
  showsWholeDraft={hasAsked}
  onsend={pressEnter}
>
  {#snippet chat()}
    <ChatView {conversation} {toTextBox} />
  {/snippet}
  {#snippet composerNotice()}
    <SendNotice {conversation} {toTextBox} />
  {/snippet}
  {#snippet composerActions()}
    <SendControls {conversation} {draft} {send} {toTextBox} />
  {/snippet}
  {#snippet status()}
    {#await version then number}
      <p>Rook version {number}</p>
    {:catch error}
      <p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>Rook's backend did not answer: {error}</p>
    {/await}
  {/snippet}
</Shell>

<style>
  .failed {
    color: var(--primary);
    font-weight: var(--strong-weight);
  }
</style>
