<!-- The Settings page: one block for each thing that can be set. -->
<script lang="ts">
  import ConnectServer from "../hub/ConnectServer.svelte";
  import HubApps from "../hub/HubApps.svelte";
  import Preferences from "./Preferences.svelte";

  /** The address of the connected server while it can be used. */
  let server = $state<string | null>(null);
</script>

<div class="page">
  <h1>Settings</h1>
  <ConnectServer onserver={(address) => (server = address)} />
  {#if server}
    <!-- Anew for each server, so nothing of the last one stays. -->
    {#key server}
      <HubApps />
    {/key}
  {/if}
  <Preferences />
</div>

<style>
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--e);
  }
</style>
