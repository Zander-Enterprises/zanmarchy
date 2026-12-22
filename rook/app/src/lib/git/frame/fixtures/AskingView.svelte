<!--
  A stand-in view, as real ones will be: it asks for its repository's data once,
  and then does something with the answer.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import type { PlaceProps } from "../places";

  let { id, name, host }: PlaceProps = $props();

  let data = $state("");
  onMount(async () => {
    data = await invoke<string>("test_data", { repository: id, host });
    await invoke("test_act", { repository: id, host, data });
  });
</script>

<h1>{name}</h1>
<p data-view>{data}</p>
