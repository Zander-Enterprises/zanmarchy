<!-- Why a commit, amend or undo was not done: what went wrong, then what was written. -->
<script lang="ts">
  import { visible } from "../../chat/text";

  let { failure }: { failure: string } = $props();

  /** The first line says what went wrong, and the rest what hooks and Git wrote. */
  const parts = $derived.by(() => {
    const [first = "", ...rest] = failure.split("\n");
    return { first, output: rest.join("\n").trimEnd() };
  });
</script>

{#if failure}
  <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(parts.first)}</p>
  {#if parts.output}
    <!-- Focusable, so that the keyboard can scroll it. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="output" role="group" aria-label="What Git and the hooks wrote" tabindex="0">
      <code>{visible(parts.output)}</code>
    </div>
  {/if}
{/if}

<style>
  p {
    overflow-wrap: anywhere;
  }
  .output {
    max-height: var(--field-limit);
    padding: var(--b);
    overflow-y: auto;
    border: var(--line);
    border-radius: var(--r);
  }
</style>
