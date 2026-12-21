<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import Shell from "./lib/shell/Shell.svelte";

  const version = invoke<string>("app_version");
</script>

<Shell>
  {#snippet status()}
    {#await version then number}
      <p>Rook version {number}</p>
    {:catch error}
      <p role="alert">Rook's backend did not answer: {error}</p>
    {/await}
  {/snippet}
</Shell>
