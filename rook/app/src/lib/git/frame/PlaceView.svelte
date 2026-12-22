<!--
  One view for one repository on one host. It hands on the values it was made
  with, because a prop always reads as the newest value: a view that goes on after
  an `await` would otherwise act on the repository chosen meanwhile.
-->
<script lang="ts">
  import { type Component, untrack } from "svelte";
  import type { PlaceProps } from "./places";

  let { View, frame, id, name, host }: PlaceProps & { View: Component<PlaceProps> } = $props();

  const fixed = untrack(() => ({ frame, id, name, host }));
</script>

<View {...fixed} />
