<!--
  Takes text only. Sending, stopping and streaming belong to the chat backend
  (#50) and the chat view (#58); the model picker (#60) goes in `tools`.
-->
<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    draft?: string;
    tools?: Snippet;
  }

  let { draft = $bindable(""), tools }: Props = $props();
</script>

<section aria-label="Composer">
  <label>
    Message
    <textarea bind:value={draft} rows="3"></textarea>
  </label>
  {#if tools}
    <div>{@render tools()}</div>
  {/if}
</section>
