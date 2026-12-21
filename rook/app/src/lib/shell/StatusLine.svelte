<!--
  The folder notice is always shown, whatever else is on the line: a Home
  session has broad access, and the plan requires that to be visible at all
  times.
-->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { folderNotice, type SessionFolder } from "./location";

  interface Props {
    folder: SessionFolder | null;
    status?: Snippet;
  }

  let { folder, status }: Props = $props();
</script>

<footer aria-label="Status">
  <p data-folder-notice={folder?.kind ?? "none"}>{folderNotice(folder)}</p>
  {@render status?.()}
</footer>
