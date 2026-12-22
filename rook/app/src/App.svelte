<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { addToDraft, receiveAsks } from "./ask";
  import EmptyState from "./lib/components/EmptyState.svelte";
  import Shell from "./lib/shell/Shell.svelte";

  const version = invoke<string>("app_version");
  let draft = $state("");

  // Text from `rook --ask` goes in the message box and is never sent.
  onMount(() => receiveAsks((texts) => (draft = addToDraft(draft, texts))));
</script>

<!-- The hint and the opening screen stay until the chat view (#58) replaces them. -->
<Shell bind:draft composerHint="Nothing you type here is sent or saved.">
  {#snippet chat()}
    <EmptyState title="What would you like to do?">Chat isn't connected yet.</EmptyState>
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
