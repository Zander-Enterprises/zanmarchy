<!-- An outline icon. Decoration only: the text beside it is its name. -->
<script lang="ts">
  import { icons, type IconName } from "./icons";

  let { name }: { name: IconName } = $props();
</script>

<svg
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.65"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"><path d={icons[name]} /></svg
>

<style>
  svg {
    width: var(--icon);
    height: var(--icon);
    flex: none;
  }
</style>
