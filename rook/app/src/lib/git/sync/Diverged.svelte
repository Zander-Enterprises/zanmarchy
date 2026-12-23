<!-- Explains that both sides have new commits. #115 puts merging in Rook here. -->
<script lang="ts">
  import { visible } from "../../chat/text";
  import type { Host } from "../frame/protocol";
  import { HOSTS } from "../frame/words";

  /** `merge`: the command for it; null when Rook can't write it out. */
  let { host, merge }: { host: Host; merge: string | null } = $props();
</script>

<p>
  Your commits and those on {HOSTS[host]} have to be merged: put together into one branch that has both. Rook can't do
  that yet. Until then nothing is lost: Rook leaves both sides as they are.
  {#if merge}
    To merge them, run this in a terminal, in the folder of this repository: <code>{visible(merge)}</code>
  {:else}
    Merge them in a terminal.
  {/if}
</p>

<style>
  p {
    overflow-wrap: anywhere;
  }
  code {
    user-select: text;
  }
</style>
