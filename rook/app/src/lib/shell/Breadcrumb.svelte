<!-- The breadcrumb in the header: where in Rook you are. -->
<script lang="ts">
  interface Props {
    /** From the outside in; the last item is the current page. */
    trail: readonly string[];
  }

  let { trail }: Props = $props();
</script>

<nav aria-label="Breadcrumb">
  <ol>
    {#each trail as item, index (index)}
      <li aria-current={index === trail.length - 1 ? "page" : undefined}>{item}</li>
    {/each}
  </ol>
</nav>
