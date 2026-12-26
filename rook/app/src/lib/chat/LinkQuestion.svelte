<!--
  Asked before a link of an answer opens. A model wrote it, so its words can name one
  place and lead to another: the whole address is shown, and Enter never says yes.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { dropRepeat } from "../git/focus";
  import Question from "../git/Question.svelte";
  import { reasonOf } from "./protocol";
  import { visible, visibleLine } from "./text";

  interface Props {
    address: string;
    onanswer: () => void;
  }

  let { address, onanswer }: Props = $props();

  /** Why the address did not open. */
  let failed = $state("");

  /** By the opener of pull requests' links, which has the rules for an address. */
  async function browse(): Promise<boolean> {
    failed = "";
    try {
      await invoke("git_pull_browse", { url: address });
      return true;
    } catch (error) {
      failed = reasonOf(error);
      return false;
    }
  }
</script>

<!-- The rest of a double click, and Enter held down, answer nothing. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div onclickcapture={dropRepeat} onkeydowncapture={dropRepeat}>
  <Question title="Open this link?" yes="Open in the browser" byEnter={false} prepare={browse} waiting="Opening…" {onanswer}>
    <p>It leads to this address, whatever its words say:</p>
    <p><code dir="ltr">{visibleLine(address)}</code></p>
    {#snippet problem()}
      {#if failed}<p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>{visible(failed)}</p>{/if}
    {/snippet}
  </Question>
</div>

<style>
  div {
    display: contents;
  }
  .failed {
    font-weight: var(--strong-weight);
  }
</style>
