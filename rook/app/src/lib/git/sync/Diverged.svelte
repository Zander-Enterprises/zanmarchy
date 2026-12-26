<!-- Says that both sides have new commits, and offers the merge (../merge). -->
<script lang="ts">
  import Button from "../../components/Button.svelte";
  import type { Name } from "../changes/protocol";
  import { nameOf } from "../changes/words";
  import type { Host } from "../frame/protocol";
  import { HOSTS } from "../frame/words";

  interface Props {
    host: Host;
    /** The server's branch. */
    theirs: Name | null;
    onmerge: (theirs: Name) => void;
  }

  let { host, theirs, onmerge }: Props = $props();
  const id = $props.id();
</script>

<div>
  <p {id}>
    Your commits and those on {HOSTS[host]} have to be merged: put together into one branch that has both. Until then
    nothing is lost: Rook leaves both sides as they are.
  </p>
  {#if theirs}
    <Button describedBy={id} onclick={() => onmerge(theirs)}>Merge {nameOf(theirs)} into your branch…</Button>
  {/if}
</div>

<style>
  div {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--a) var(--c);
  }
  p {
    overflow-wrap: anywhere;
  }
</style>
