<!-- The Git page's own drawings. Decoration only: the words beside each are its name. -->
<script lang="ts" module>
  const DRAWINGS = {
    repository: "M3.5 13V3a1 1 0 0 1 1-1h8v10h-8a1 1 0 0 0 0 2h8M6 5h4",
    branch:
      "M2.5 12.5a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0M10.5 3.5a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0M4 11V2M4 11c4-.5 7-2.5 8-6",
    fetch: "M13 6a5 5 0 0 0-9-1L3 6M3 2.5V6h3.5M3 10a5 5 0 0 0 9 1l1-1M13 13.500V10H9.5",
    push: "M8 14V3M4 7l4-4 4 4",
    pull: "M8 2v11M4 9l4 4 4-4",
    server: "M2.5 2.5h11v4h-11zM2.5 9.500h11v4h-11zM5 4.500h.01M5 11.500h.01",
  };
  export type SignName = keyof typeof DRAWINGS;
</script>

<script lang="ts">
  let { name }: { name: SignName } = $props();
</script>

<svg class="git-sign" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" aria-hidden="true"
  ><path d={DRAWINGS[name]} /></svg
>

<style>
  svg {
    flex: none;
    width: var(--git-sign);
    height: var(--git-sign);
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
