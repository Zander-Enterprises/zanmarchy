<!-- The Settings page: one block for each thing that can be set. -->
<script lang="ts">
  import ConnectServer from "../hub/ConnectServer.svelte";
</script>

<div class="page">
  <h1>Settings</h1>
  <ConnectServer />
</div>

<style>
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--e);
  }
</style>
