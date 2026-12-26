<!--
  The editor beside a project's chat: the file tree, the tabs, the file and a
  line about it. What is open is kept in Files, so it stays when the page goes.
-->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import IconButton from "../components/IconButton.svelte";
  import Spinner from "../components/Spinner.svelte";
  import { hasNoFocus } from "../git/focus";
  import CodeEditor from "./CodeEditor.svelte";
  import Compare from "./Compare.svelte";
  import EditorQuestions from "./EditorQuestions.svelte";
  import { filesOf, type Tab } from "./files.svelte";
  import FileTree from "./FileTree.svelte";
  import OpenByName from "./OpenByName.svelte";
  import TabStrip from "./TabStrip.svelte";
  import { baseName } from "./tree";

  interface Props {
    session: number;
    /** The chat's project folder, kept apart from other folders of the chat. */
    folder: string;
    /** The project's name, as the sidebar has it. */
    project: string;
    /** Back to the chat page. */
    onback: () => void;
  }

  // The name has a default: on the way to another section the page can lose what it was given first.
  let { session, folder, project = "", onback }: Props = $props();

  // Then the files that were shown stay, as nothing else tells what they are of.
  let known = untrack(() => filesOf(session, folder));
  const files = $derived.by(() => {
    if (session !== undefined && folder !== undefined) known = filesOf(session, folder);
    return known;
  });
  const id = $props.id();
  const panelId = `${id}-panel`;
  const tabIdBase = `${id}-tab`;
  const activeIndex = $derived(files.tabs.findIndex((one) => one.path === files.active));

  let page = $state<HTMLElement>();
  let tree = $state<ReturnType<typeof FileTree>>();
  let editor = $state<ReturnType<typeof CodeEditor>>();
  let line = $state(1);
  let column = $state(1);
  /** The file whose editor takes the focus as soon as it is there. */
  let wanted = $state<string | null>(null);
  let comparison = $state.raw<{ tab: Tab; disk: string | null; diskVersion: number } | null>(null);
  let comparisonSeq = 0;
  let bar = $state<HTMLElement>();
  let isFinding = $state(false);
  /** What had the focus before the box for a name. */
  let beforeFinding: Element | null = null;

  const tab = $derived(files.tabs.find((one) => one.path === files.active));
  const isRust = $derived(tab?.path.endsWith(".rs") ?? false);
  const isComparing = $derived(comparison !== null && comparison.tab === tab && tab.isChangedOnDisk);

  const saveState = $derived.by(() => {
    if (!tab) return "";
    if (tab.stamp === null) return tab.problem ? "Not opened" : "Opening…";
    if (tab.isSaving) return "Saving…";
    if (tab.isChangedOnDisk) return "Changed on disk";
    return tab.isUnsaved ? "Unsaved" : "Saved";
  });
  /** For a screen reader, which sees no mark on a tab. */
  const news = $derived(tab ? `${visible(baseName(tab.path))}: ${saveState}` : "");

  onMount(() => {
    void files.reload();
    void files.checkDisk();
    // The button that led here is gone.
    void tick().then(() => {
      if (!hasNoFocus()) return;
      if (tab) wanted = tab.path;
      else tree?.focus();
    });
  });

  // Once the project is listed, if the focus still has no place.
  let hasListed = false;
  $effect(() => {
    if (hasListed || !files.peek("")?.entries.length) return;
    hasListed = true;
    void tick().then(() => {
      if (hasNoFocus() && !files.active) tree?.focus();
    });
  });

  // Another folder of the same chat shows its own files.
  let shownFiles = untrack(() => files);
  $effect(() => {
    if (files === shownFiles) return;
    shownFiles = files;
    hasListed = false;
    wanted = null;
    isFinding = false;
    comparisonSeq++;
    comparison = null;
    void files.reload();
    void files.checkDisk();
  });

  // Keep the comparison in step with the tab and the disk version.
  $effect(() => {
    const current = comparison;
    if (current === null) return;
    if (current.tab !== tab || !current.tab.isChangedOnDisk) {
      comparisonSeq++;
      comparison = null;
      return;
    }
    if (current.tab.diskVersion !== current.diskVersion) void compare(current.tab);
  });

  $effect(() => {
    if (wanted === null || !editor || tab?.path !== wanted || tab.stamp === null) return;
    const target = editor;
    wanted = null;
    void tick().then(() => target.focus());
  });

  function open(path: string) {
    wanted = path;
    void files.open(path);
  }

  /** Puts the focus on the open file, or on the tree, if what had it has gone. */
  async function keepFocus() {
    await tick();
    if (!hasNoFocus()) return;
    if (editor) editor.focus();
    else tree?.focus();
  }

  function close(path: string) {
    files.close(path);
    void keepFocus();
  }

  async function save() {
    if (tab) await files.save(tab.path);
  }

  async function keepMine(path: string) {
    const answered = files.keepMine(path);
    await answered;
    await keepFocus();
  }

  async function takeDisk(path: string) {
    await files.takeDisk(path);
    await keepFocus();
  }

  async function compare(one: Tab) {
    const seq = ++comparisonSeq;
    const diskVersion = one.diskVersion;
    if (files.active !== one.path || !files.tabs.includes(one)) return;
    const disk = await files.diskText(one.path);
    if (seq !== comparisonSeq) return;
    if (files.active !== one.path || !files.tabs.includes(one) || !one.isChangedOnDisk) return;
    if (one.diskVersion !== diskVersion) {
      void compare(one);
      return;
    }
    comparison = { tab: one, disk, diskVersion };
  }

  async function endComparison() {
    comparisonSeq++;
    comparison = null;
    await tick();
    bar?.querySelector<HTMLElement>("button:last-of-type")?.focus();
  }

  function switchTab(step: number) {
    const at = files.tabs.findIndex((one) => one.path === files.active);
    const to = files.tabs[(at + step + files.tabs.length) % files.tabs.length];
    if (!to) return;
    files.show(to.path);
    wanted = to.path;
  }

  function findByName() {
    beforeFinding = document.activeElement;
    isFinding = true;
  }

  /** Opens the chosen file, or gives the focus back. */
  async function found(path: string | null) {
    isFinding = false;
    await tick();
    if (path !== null) return open(path);
    // The editor's text is in a shadow root, which only it can focus.
    if (beforeFinding?.shadowRoot) editor?.focus();
    else (beforeFinding as HTMLElement | null)?.focus();
    await keepFocus();
  }

  /** Ctrl+S from anywhere in the window; the other keys only from in here. */
  function shortcut(event: KeyboardEvent) {
    const isChord = event.ctrlKey && !event.shiftKey && !event.altKey && !event.metaKey;
    if (!isChord || document.querySelector("dialog[open]")) return;
    const key = event.key.toLowerCase();
    const isInside = page !== undefined && event.composedPath().includes(page);
    if (key === "s") {
      event.preventDefault();
      if (!event.repeat) void save();
    } else if (isInside && key === "p") {
      event.preventDefault();
      if (!event.repeat) findByName();
    } else if (isInside && key === "w" && files.active !== null) {
      event.preventDefault();
      if (!event.repeat) close(files.active);
    } else if (isInside && (key === "pageup" || key === "pagedown")) {
      event.preventDefault();
      switchTab(key === "pageup" ? -1 : 1);
    }
  }
</script>

<!-- Files are changed in other programs too. -->
<svelte:window onkeydown={shortcut} onfocus={() => files.checkDisk()} />

<div class="page" bind:this={page}>
  <h1 class="sr-only">Files of {visible(project)}</h1>
  <p role="status" class="sr-only">{news}</p>
  <div class="side">
    <div class="top">
      <Button form="ghost" label="Back to chat" onclick={onback}><span aria-hidden="true">‹ Chat</span></Button>
      <p class="project" title={visible(project)}>{visible(project)}</p>
      <IconButton form="ghost" label="Reload the file list" icon="updates" onclick={() => files.reload()} />
    </div>
    <FileTree bind:this={tree} {files} onopen={open} />
  </div>

  <div class="main">
    <div class="top">
      <TabStrip {files} onclose={close} {panelId} {tabIdBase} />
      {#if tab}
        <div class="save">
          <Button
            form={tab.isUnsaved ? "primary" : "ghost"}
            unavailable={!tab.isUnsaved || tab.isSaving}
            onclick={save}>Save</Button
          >
        </div>
      {/if}
    </div>

    {#if tab?.isChangedOnDisk}
      <div class="bar" role="alert" bind:this={bar}>
        <p><span aria-hidden="true">{"! "}</span>This file changed on the disk.</p>
        <div class="answers">
          <Button onclick={() => keepMine(tab.path)}>Keep mine</Button>
          <Button onclick={() => takeDisk(tab.path)}>Take the disk's</Button>
          <Button onclick={() => compare(tab)}>Compare</Button>
        </div>
      </div>
    {/if}
    {#if tab?.problem && tab.stamp !== null}
      <p class="bar" role="alert"><span aria-hidden="true">{"! "}</span>{visible(tab.problem)}</p>
    {/if}

    <div
      class="body"
      id={panelId}
      role="tabpanel"
      aria-labelledby={tab ? `${tabIdBase}-${activeIndex}` : undefined}
    >
      {#if !tab}
        <div class="empty">
          <strong>No file open</strong>
          <p>Choose a file on the left. Arrows move in the tree, Enter opens, Ctrl+S saves.</p>
        </div>
      {:else if tab.stamp === null && tab.problem}
        <div class="alone">
          <ErrorPanel title="This file was not opened" reason={visible(tab.problem)}>
            <Button onclick={() => close(tab.path)}>Close the tab</Button>
          </ErrorPanel>
        </div>
      {:else if tab.stamp === null}
        <div class="alone"><Spinner>Opening {visible(baseName(tab.path))}…</Spinner></div>
      {:else}
        <!-- Hidden, not gone, while comparing: the editor keeps its place. -->
        <div class={["code", { away: isComparing }]}>
          <CodeEditor
            bind:this={editor}
            file={tab}
            text={tab.text}
            version={tab.version}
            {isRust}
            label="Code of {visible(tab.path)}"
            onchange={(file, text) => files.edit((file as Tab).path, text)}
            onplace={(atLine, atColumn) => ([line, column] = [atLine, atColumn])}
          />
        </div>
        {#if isComparing && comparison}
          <Compare mine={tab.text} disk={comparison.disk} {isRust} onclose={endComparison} />
        {/if}
      {/if}
    </div>

    <div class="foot">
      {#if tab}
        <p class="path" title={visible(tab.path)}><bdi>{visible(tab.path)}</bdi></p>
        {#if tab.stamp !== null}
          <p>Ln {line}, Col {column}</p>
          <p>{isRust ? "Rust" : "Plain text"}</p>
        {/if}
        <p class="state">{saveState}</p>
      {/if}
    </div>
  </div>
</div>

<EditorQuestions {files} onanswered={keepFocus} />
{#if isFinding}
  <OpenByName session={files.session} onclose={found} />
{/if}

<style>
  .page {
    container: editor / inline-size;
    display: flex;
    height: 100%;
    min-height: 0;
  }
  .side {
    display: flex;
    flex: none;
    flex-direction: column;
    width: var(--editor-tree);
    min-height: 0;
    border-right: var(--line);
  }
  .main {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  /* Its line meets the tray's. */
  .top {
    display: flex;
    flex: none;
    align-items: center;
    height: var(--bar-height);
    border-bottom: var(--line);
  }
  .side .top {
    gap: var(--a);
    padding-inline: var(--a);
  }
  .project {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    font-size: var(--sm);
    font-weight: var(--primary-weight);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .save {
    flex: none;
    padding-inline: var(--b);
  }
  .bar {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
    max-height: var(--field-limit);
    padding: var(--a) var(--c);
    overflow-y: auto;
    border-bottom: var(--line);
    background: var(--surface);
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
  .bar p {
    margin-right: auto;
  }
  /* Together on the message's line, or together below it. */
  .answers {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
  .body {
    flex: 1;
    min-height: 0;
    background: var(--surface);
  }
  .code {
    height: 100%;
  }
  .away {
    display: none;
  }
  .alone {
    height: 100%;
    padding: var(--f);
    overflow: auto;
  }
  .empty {
    display: grid;
    place-content: center;
    justify-items: center;
    gap: var(--b);
    height: 100%;
    padding: var(--f);
    color: var(--secondary);
    font-size: var(--sm);
    text-align: center;
  }
  .empty > strong {
    color: var(--primary);
    font-size: var(--lead);
    font-weight: var(--lead-weight);
  }
  .foot {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--b);
    min-height: var(--editor-row);
    padding-inline: var(--c);
    border-top: var(--line);
    color: var(--secondary);
    font-size: var(--xs);
    white-space: nowrap;
  }
  /* A long path loses its start, so the file's name stays. */
  .path {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    direction: rtl;
    text-align: left;
    text-overflow: ellipsis;
  }
  .state {
    color: var(--primary);
  }
</style>
