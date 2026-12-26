<!-- Why something can't be done: its first sentence on the page, and the rest behind an ⓘ. -->
<script lang="ts">
  import Info from "./Info.svelte";

  interface Props {
    /** On the paragraph, which holds the whole text for `aria-describedby`. */
    id: string;
    text: string;
    /** The name of the ⓘ button, when there is more than one sentence. */
    label: string;
    role?: "status";
  }

  let { id, text, label, role }: Props = $props();

  const end = $derived(/[.!?](?=\s+\p{Lu})/u.exec(text));
  const first = $derived(end ? text.slice(0, end.index + 1) : text);
  const rest = $derived(end ? text.slice(end.index + 1).trim() : "");
</script>

<div>
  <p {id} {role}>{first}{#if rest}<span class="sr-only">{` ${rest}`}</span>{/if}</p>
  {#if rest}
    <Info {label}><p>{rest}</p></Info>
  {/if}
</div>

<style>
  div {
    display: flex;
    align-items: center;
    gap: var(--a);
  }
  div > p {
    min-width: 0;
    overflow-wrap: anywhere;
    white-space: pre-line;
  }
</style>
