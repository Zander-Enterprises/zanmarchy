<!-- Paths and names in a text, marked as a judged line is, each part laid out from left to
  right on its own, so that a right-to-left name can't show its start at its end. -->
<script lang="ts">
  import { namePiecesOf, sentencePiecesOf } from "./judged";
  import Pieces from "./Pieces.svelte";

  // `between` has one group, which keeps what stands between the parts. In a sentence the
  // parts are not all names, so blanks at their ends are left unmarked.
  let { text, between, isSentence = false }: { text: string; between: RegExp; isSentence?: boolean } = $props();
  const piecesOf = $derived(isSentence ? sentencePiecesOf : namePiecesOf);
</script>

{#each text.split(between) as part, index (index)}{#if index % 2}{part}{:else}<bdi dir="ltr"><Pieces shown={piecesOf(part)} /></bdi>{/if}{/each}
