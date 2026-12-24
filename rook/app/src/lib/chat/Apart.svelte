<!--
  Text with each part on its own, so that names in right-to-left letters can't
  swap places. The expression's group keeps what is between the parts.
-->
<script lang="ts">
  let { text, between }: { text: string; between: RegExp } = $props();
</script>

{#each text.split(between) as part, index (index)}{#if index % 2}{part}{:else}<bdi>{part}</bdi>{/if}{/each}
