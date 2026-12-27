<!--
  The open files. One stop for Tab: Left, Right, Home and End switch, Delete
  closes. Two files of one name also show their folders.
-->
<script lang="ts">
  import { tick } from "svelte";
  import { visible } from "../chat/text";
  import EditorIcon from "./EditorIcon.svelte";
  import type { Files, Tab } from "./files.svelte";
  import { iconOf } from "./icons";
  import { baseName, folderOf } from "./tree";

  interface Props {
    files: Files;
    /** A close was asked for, from a button or the Delete key. */
    onclose: (path: string) => void;
    /** The editor part this tablist controls. */
    panelId: string;
    /** Goes before each tab's number, for its id and description. */
    tabIdBase: string;
  }

  let { files, onclose, panelId, tabIdBase }: Props = $props();

  let list = $state<HTMLElement>();
  const names = $derived(files.tabs.map((tab) => baseName(tab.path)));
  const isShared = (tab: Tab) => names.indexOf(baseName(tab.path)) !== names.lastIndexOf(baseName(tab.path));

  // The open tab is scrolled into the strip, however many there are.
  $effect(() => {
    // The unsaved mark widens the tab.
    void files.tabs.find((tab) => tab.path === files.active)?.isUnsaved;
    // The whole tab, with its close button.
    void tick().then(() => list?.querySelector(".active")?.scrollIntoView?.({ inline: "nearest", block: "nearest" }));
  });

  async function pressed(event: KeyboardEvent) {
    if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    const at = files.tabs.findIndex((tab) => tab.path === files.active);
    if (event.key === "Delete" && files.active !== null) {
      event.preventDefault();
      return onclose(files.active);
    }
    const count = files.tabs.length;
    const targets: Record<string, number> = {
      ArrowRight: (at + 1) % count,
      ArrowLeft: (at - 1 + count) % count,
      Home: 0,
      End: count - 1,
    };
    const to = files.tabs[targets[event.key] ?? -1];
    if (!to) return;
    event.preventDefault();
    files.show(to.path);
    await tick();
    list?.querySelector<HTMLElement>("[aria-selected=true]")?.focus();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_interactive_supports_focus -->
<!-- With no scrollbar, the wheel moves the strip sideways. -->
<div
  bind:this={list}
  role="tablist"
  aria-label="Open files"
  onkeydown={pressed}
  onwheel={(event) => (event.currentTarget.scrollLeft += event.deltaY)}
>
  {#each files.tabs as tab, index (tab.path)}
    {const isActive = $derived(tab.path === files.active)}
    {const name = $derived(visible(baseName(tab.path)))}
    <div role="presentation" class={["tab", { active: isActive }]}>
      <button
        type="button"
        role="tab"
        id={`${tabIdBase}-${index}`}
        class="name"
        aria-selected={isActive}
        aria-controls={panelId}
        aria-describedby={`${tabIdBase}-desc-${index}`}
        tabindex={isActive ? 0 : -1}
        title={visible(tab.path)}
        onclick={() => files.show(tab.path)}
      >
        <EditorIcon name={iconOf(tab.path)} />
        <span class="base">{name}</span>
        {#if isShared(tab)}<span class="folder">{visible(folderOf(tab.path) || "./")}</span>{/if}
        {#if tab.isUnsaved}
          <span class="dot" aria-hidden="true">●</span><span class="sr-only">, unsaved</span>
        {/if}
      </button>
      <!-- For the mouse only: Delete or Ctrl+W closes from the keyboard. -->
      <button
        type="button"
        class="close"
        tabindex="-1"
        aria-hidden="true"
        aria-label="Close {visible(tab.path)}"
        title="Close (Ctrl+W)"
        onclick={() => onclose(tab.path)}><EditorIcon name="close" /></button
      >
    </div>
  {/each}
</div>
{#each files.tabs as tab, index (tab.path)}
  <span id={`${tabIdBase}-desc-${index}`} class="sr-only">Delete or Ctrl+W closes this file.</span>
{/each}

<style>
  [role="tablist"] {
    display: flex;
    flex: 1;
    min-width: 0;
    height: 100%;
    overflow: auto hidden;
    scrollbar-width: none;
  }
  .tab {
    display: flex;
    flex: none;
    align-items: center;
    max-width: min(var(--editor-tab), 100%);
    padding-right: var(--a);
    border-right: var(--line);
    border-top: var(--focus);
    border-top-color: transparent;
    color: var(--secondary);
    font-size: var(--sm);
  }
  .tab:hover {
    background: var(--hover);
  }
  .active {
    border-top-color: var(--primary);
    background: var(--canvas);
    color: var(--primary);
  }
  button {
    cursor: pointer;
  }
  button:focus-visible {
    outline-offset: var(--ring-inset);
  }
  .name {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--b);
    min-width: 0;
    height: 100%;
    padding: 0 var(--b) 0 var(--c);
    white-space: nowrap;
  }
  .base {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .folder {
    overflow: hidden;
    color: var(--secondary);
    font-size: var(--xs);
    text-overflow: ellipsis;
  }
  .dot {
    color: var(--attention);
    font-size: var(--xs);
  }
  .close {
    display: grid;
    flex: none;
    place-content: center;
    width: var(--editor-row);
    height: var(--editor-row);
    border-radius: var(--r);
    color: var(--secondary);
  }
  .close:hover {
    background: var(--edge);
    color: var(--primary);
  }
</style>
