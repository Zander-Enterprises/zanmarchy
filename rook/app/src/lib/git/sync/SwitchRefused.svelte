<!--
  Why a switch or a pull was refused because of files here, and what the owner can
  do. #112 adds putting the changes aside to it.
-->
<script lang="ts">
  import { visible } from "../../chat/text";

  interface Props {
    kind: "local_changes" | "in_the_way";
    /** The backend's words, with the files. */
    message: string;
    isPull?: boolean;
  }

  let { kind, message, isPull = false }: Props = $props();
</script>

<div role="alert">
  <p class="lines"><span aria-hidden="true">{"! "}</span>{visible(message)}</p>
  {#if isPull && kind === "local_changes"}
    <!-- What to do is in the backend's words. -->
    <p>
      Git keeps one version of each file in the folder, so a pull would replace your changes. Rook never throws them
      away by itself. The Changes view is where you commit them.
    </p>
  {:else if isPull}
    <p>
      Git has no copy of these files, so it could not bring them back. You can move or rename them in a file manager and
      pull again. Or the pull can wait.
    </p>
  {:else if kind === "local_changes"}
    <p>
      Git keeps one version of each file in the folder, so going on would replace your changes. You can commit them on
      this branch, in the Changes view, and try again. Or stay on this branch. Rook never throws them away by itself.
    </p>
  {:else}
    <p>
      Git has no copy of these files, so it could not bring them back. You can move or rename them in a file manager and
      try again. Or stay on this branch.
    </p>
  {/if}
</div>

<style>
  div {
    display: grid;
    gap: var(--b);
  }
  p {
    overflow-wrap: anywhere;
  }
  .lines {
    white-space: pre-line;
  }
</style>
