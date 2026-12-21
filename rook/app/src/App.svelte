<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  const version = invoke<string>("app_version");
</script>

<main>
  <h1>Rook</h1>
  {#await version then number}
    <p>Version {number}</p>
  {:catch error}
    <p role="alert">Rook's backend did not answer: {error}</p>
  {/await}
</main>
