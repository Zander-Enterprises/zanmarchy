<!-- A file's path on one line: the folder dimmed and cut first, the file's name bright. -->
<script lang="ts">
  let { path }: { path: string } = $props();

  // A trailing slash (a repository inside this one) stays with its name.
  const cut = $derived(path.lastIndexOf("/", path.length - 2) + 1);
</script>

<span class="path"><span class="folder">{path.slice(0, cut)}</span><span class="name">{path.slice(cut)}</span></span>

<style>
  .path {
    display: flex;
    min-width: 0;
    white-space: pre;
  }
  .folder {
    flex: 0 1000 auto;
    min-width: 0;
    overflow: hidden;
    color: var(--secondary);
    text-overflow: ellipsis;
  }
  /* Not shrunk, or a fraction of a pixel would cut its last letters. */
  .name {
    flex: none;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
