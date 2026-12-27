<!-- One of the editor's drawings. Decoration only: the text beside it is its name. -->
<script lang="ts">
  import { type EditorIconName, editorIcons } from "./icons";

  let { name }: { name: EditorIconName } = $props();
</script>

<svg
  class="icon-{name}"
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.65"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"><path d={editorIcons[name]} /></svg
>

<style>
  svg {
    flex: none;
    width: var(--editor-icon);
    height: var(--editor-icon);
  }
  .icon-rust {
    color: var(--syntax-number);
  }
  .icon-code {
    color: var(--syntax-name);
  }
  .icon-type {
    color: var(--syntax-type);
  }
  .icon-function {
    color: var(--syntax-keyword);
  }
</style>
