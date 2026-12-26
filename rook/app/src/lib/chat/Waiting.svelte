<!-- The sign that an answer is still being worked on: a spinner, what is known of it, and the
  time it has taken. It is no live region, so a screen reader doesn't read the time each second. -->
<script lang="ts">
  import Spinner from "../components/Spinner.svelte";
  import { elapsed } from "./words";

  interface Props {
    /** When the answer was asked for, in milliseconds. */
    since: number;
    doing: string;
  }

  let { since, doing }: Props = $props();

  let now = $state(Date.now());

  $effect(() => {
    const clock = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(clock);
  });
</script>

<div>
  <Spinner silent>{doing} <span>{elapsed(now - since)}</span></Spinner>
</div>

<style>
  div {
    color: var(--secondary);
    font-size: var(--xs);
    font-variant-numeric: tabular-nums;
  }
</style>
