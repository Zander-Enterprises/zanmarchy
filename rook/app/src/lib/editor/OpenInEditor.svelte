<!-- "Open in the editor" for a changed file, only where some chat's files hold it. -->
<script lang="ts">
  import { getContext } from "svelte";
  import Button from "../components/Button.svelte";
  import type { Change } from "../git/changes/protocol";
  import { fileOf, OPEN_FROM_GIT, type OpenFromGit } from "./fromGit";

  let { repository, change }: { repository: string; change: Change | undefined } = $props();

  // The Git page is also mounted on its own, where there is no editor to go to.
  const openFromGit = getContext<OpenFromGit | undefined>(OPEN_FROM_GIT);
  const open = $derived.by(() => {
    const file = change ? fileOf(repository, change) : null;
    return file === null ? null : (openFromGit?.(file) ?? null);
  });
</script>

{#if open}
  <div>
    <Button form="ghost" onclick={open}>Open in the editor</Button>
  </div>
{/if}

<style>
  div {
    display: flex;
    flex: none;
    justify-content: flex-end;
    padding-inline: var(--c);
    border-bottom: var(--line);
  }
</style>
