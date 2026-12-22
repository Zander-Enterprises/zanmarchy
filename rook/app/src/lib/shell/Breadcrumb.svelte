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

<style>
  nav {
    min-width: 0;
    font-size: var(--sm);
  }
  ol {
    display: flex;
    align-items: center;
    gap: var(--b);
    padding: 0;
    overflow: hidden;
    list-style: none;
    white-space: nowrap;
  }
  li {
    display: var(--ancestors);
    color: var(--secondary);
  }
  /* The second form keeps the slash out of what a screen reader says. */
  li:not(:last-child)::after {
    content: " /";
    content: " /" / "";
  }
  li:last-child {
    display: block;
    overflow: hidden;
    color: var(--primary);
    font-weight: var(--strong-weight);
    text-overflow: ellipsis;
  }
</style>
