<!-- An answer's words, drawn from their Markdown, piece by piece. -->
<script lang="ts">
  import { piecesOf } from "./markdown";
  import Piece from "./Piece.svelte";

  interface Props {
    text: string;
    /** Whether more may be added at the end. */
    isRunning: boolean;
    say: (words: string) => void;
  }

  let { text, isRunning, say }: Props = $props();

  const pieces = $derived(piecesOf(text));
</script>

{#each pieces as piece, index (index)}
  <Piece source={piece} isOpen={isRunning && index === pieces.length - 1} {say} />
{/each}
