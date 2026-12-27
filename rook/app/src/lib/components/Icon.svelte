<!-- An outline icon. Decoration only: the text beside it is its name. -->
<script lang="ts">
  import type { Icon } from "../hub/protocol";
  import { appIcons, frameIcons, icons, type IconName } from "./icons";

  /** One of Rook's own icons, or one of a hub app's. */
  let props: { name: IconName; app?: never } | { app: Icon; name?: never } = $props();
  const drawing = $derived(props.app ? appIcons[props.app] : { ...icons, ...frameIcons }[props.name]);
</script>

<svg
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.65"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"><path d={drawing} /></svg
>

<style>
  svg {
    width: var(--icon);
    height: var(--icon);
    flex: none;
  }
</style>
