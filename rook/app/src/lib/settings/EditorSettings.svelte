<!-- The Editor look page in Settings: how code looks, with a sample of it. -->
<script lang="ts">
  import Button from "../components/Button.svelte";
  import CodeEditor from "../editor/CodeEditor.svelte";
  import { FONT_SIZES, look, TAB_WIDTHS, THEMES, type Theme, USUAL } from "../editor/look.svelte";
  import "../hub/block.css";
  import { changeLook, lookSettings } from "./lookSettings.svelte";

  const id = $props.id();

  const SWITCHES = [
    ["wrap", "Wrap long lines"],
    ["line_numbers", "Line numbers"],
    ["indent_guides", "Indent guides"],
  ] as const;

  // Made up. Tabs show the tab width, and the long line shows wrapping.
  const SAMPLE = `// A made-up sample: a small shelf of books.
struct Shelf {
\ttitles: Vec<String>,
}

impl Shelf {
\tfn longest(&self) -> Option<&String> {
\t\tif self.titles.is_empty() {
\t\t\treturn None;
\t\t}
\t\tself.titles.iter().max_by_key(|title| title.chars().count()) // the last of equally long ones wins
\t}
}
`;
</script>

<div class="page">
  <h1>Editor look</h1>
  <section class="hub-block choices" aria-labelledby="{id}-look">
    <h2 id="{id}-look">Look</h2>
    <label for="{id}-theme">Theme</label>
    <select
      id="{id}-theme"
      value={look.theme}
      disabled={!lookSettings.isRead}
      onchange={(event) => changeLook({ theme: event.currentTarget.value as Theme })}
    >
      {#each Object.entries(THEMES) as [theme, name] (theme)}
        <option value={theme}>{name}</option>
      {/each}
    </select>
    <label for="{id}-size">Size of code</label>
    <select
      id="{id}-size"
      value={look.font_size}
      disabled={!lookSettings.isRead}
      onchange={(event) => changeLook({ font_size: Number(event.currentTarget.value) })}
    >
      {#each FONT_SIZES as size (size)}
        <option value={size}>{size} px</option>
      {/each}
    </select>
    <label for="{id}-tab">Tab width</label>
    <select
      id="{id}-tab"
      value={look.tab_width}
      disabled={!lookSettings.isRead}
      onchange={(event) => changeLook({ tab_width: Number(event.currentTarget.value) })}
    >
      {#each TAB_WIDTHS as width (width)}
        <option value={width}>{width} spaces</option>
      {/each}
    </select>
    {#each SWITCHES as [name, label] (name)}
      <label class="switch">
        <input
          type="checkbox"
          checked={look[name]}
          disabled={!lookSettings.isRead}
          onchange={(event) => changeLook({ [name]: event.currentTarget.checked })}
        />
        {label}
      </label>
    {/each}
    <Button disabled={!lookSettings.isRead} onclick={() => void changeLook(USUAL)}>Back to the usual</Button>
    {#if lookSettings.failed}
      <p role="alert"><span aria-hidden="true">{"! "}</span>{lookSettings.failed}</p>
    {/if}
  </section>
  <section class="hub-block sample" aria-labelledby="{id}-preview">
    <h2 id="{id}-preview">Preview</h2>
    <div class="preview">
      <CodeEditor label="Preview of the editor" text={SAMPLE} path="sample.rs" isReadOnly />
    </div>
  </section>
</div>

<style>
  /* The sample stands beside the choices, or below them where there is no room. */
  .page {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: var(--e);
  }
  h1 {
    flex-basis: 100%;
  }
  .choices {
    flex: 1 1 var(--editor-choices);
    min-width: 0;
  }
  .sample {
    flex: 3 1 var(--editor-sample);
    min-width: 0;
  }
  select {
    width: fit-content;
    max-width: 100%;
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  .switch {
    display: flex;
    align-items: center;
    gap: var(--b);
    min-height: var(--hit);
  }
  .preview {
    height: var(--editor-preview);
    border: var(--line);
  }
</style>
